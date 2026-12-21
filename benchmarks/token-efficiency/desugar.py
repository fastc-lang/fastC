#!/usr/bin/env python3
"""Desugar the compact fastC dialect back to fastC 1.1, so model output
written in the compact syntax can be compiled and proved with today's
fastc. This is a measurement shim, not a proposed implementation: the
real feature would live in the parser and type checker.

Handled (the eval dialect, see compact.EVAL_DIALECT):

- C4  `fn f(x: i32) { ... }`     -> `fn f(x: i32) -> void { ... }`
- C9  `x += y;`                  -> `x = (x + y);`
- C5  `if c {` / `while c {`     -> `if (c) {` / `while (c) {`
- C3  `a + b + c` (one operator) -> `((a + b) + c)`; mixed operators are
      left alone, so the parser still rejects `a + b * c`
- C1  `let x = e;`               -> `let x: T = e;`
- C2  `x + 1` with `x: i64`      -> `x + cast(i64, 1)` (only if the literal
      fits in the type; otherwise the type error stays)

C1 and C2 need types. Obvious cases (literals, casts, struct literals,
variables, calls with a known return type) are inferred syntactically.
For the rest, with `fastc` available, desugar runs `fastc check` as a
type oracle: an unknown `let` is annotated with a sentinel type, and the
"expected `<sentinel>`, got `T`" error gives T; a literal in a mismatch
"expected `T`, got `i32`" becomes `cast(T, lit)`. Rounds repeat until
nothing changes. Edits never add or remove a newline, so compiler line
numbers still match the model's text.

Text already in fastC 1.1 syntax comes back unchanged.

    python3 desugar.py prog.compact.fc > prog.fc
    python3 desugar.py prog.compact.fc --no-oracle
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
import tempfile
from dataclasses import dataclass, field
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from compact import SigTable, default_sigs, infer, parse_params, split_level  # noqa: E402
from fclex import (ASSOC_OPS, COMPOUND_OPS, NUMERIC_TYPES, Group, Tok, build_tree,  # noqa: E402
                   compact_text, find_chains, is_group, is_tok, lex, literal_fits, mk,
                   sig_items, tree_text)

REPO = Path(__file__).resolve().parent.parent.parent
FASTC = REPO / "target" / "release" / "fastc"
SENTINELS = ["opt(bool)", "bool"]
MAX_ROUNDS = 12


@dataclass
class Result:
    text: str
    changed: bool
    notes: list[str] = field(default_factory=list)
    oracle_rounds: int = 0
    unresolved: list[str] = field(default_factory=list)
    sugar: dict[str, int] = field(default_factory=dict)


# ----- syntactic stages ---------------------------------------------------------


def _walk(items: list, fn, owner=None) -> None:
    sig = sig_items(items)
    for p, i in enumerate(sig):
        it = items[i]
        if isinstance(it, Group):
            if p > 0 and is_tok(items[sig[p - 1]], kind="annot"):
                continue
            _walk(it.items, fn, items[sig[p - 1]] if p > 0 else None)
    fn(items, owner)


def d_void(src: str) -> tuple[str, int]:
    tree = build_tree(lex(src))
    n = 0

    def fn(items, owner):
        nonlocal n
        sig = sig_items(items)
        for p in range(len(sig) - 2):
            if not (is_tok(items[sig[p]], "fn") and is_tok(items[sig[p + 1]], kind="ident")):
                continue
            q = p + 2
            if q < len(sig) and is_group(items[sig[q]], "["):
                q += 1
            if q + 1 >= len(sig) or not is_group(items[sig[q]], "("):
                continue
            nxt = items[sig[q + 1]]
            if is_group(nxt, "{") or is_tok(nxt, ";"):
                g = items[sig[q]]
                items[sig[q]] = Group(g.open, g.items, mk(g.close.text + " -> void"))
                n += 1

    def closures(items, owner):
        # `|x: i32| { ... }` -> `|x: i32| -> void { ... }`
        nonlocal n
        sig = sig_items(items)
        for p in range(1, len(sig)):
            if is_group(items[sig[p]], "{") and is_tok(items[sig[p - 1]]) \
                    and items[sig[p - 1]].text in ("|", "||"):
                items[sig[p - 1]] = mk(items[sig[p - 1]].text + " -> void")
                n += 1

    _walk(tree, fn)
    _walk(tree, closures)
    return tree_text(tree), n


def d_compound(src: str) -> tuple[str, int]:
    tree = build_tree(lex(src))
    n = 0

    def fn(items, owner):
        nonlocal n
        sig = sig_items(items)
        for p, i in enumerate(sig):
            t = items[i]
            if not (is_tok(t) and t.text.endswith("=") and t.text[:-1] in COMPOUND_OPS):
                continue
            q = p - 1
            while q >= 0 and not is_tok(items[sig[q]], ";") and not is_group(items[sig[q]], "{"):
                q -= 1
            lhs = tree_text(items[sig[q + 1]:i]).strip() if q + 1 < p else None
            if not lhs:
                continue
            e = p + 1
            while e < len(sig) and not is_tok(items[sig[e]], ";"):
                e += 1
            rhs_nodes = [items[sig[j]] for j in range(p + 1, e)]
            if not rhs_nodes:
                continue
            rhs = tree_text(items[sig[p + 1]:sig[e - 1] + 1]).strip()
            _, chains = find_chains(rhs_nodes)
            single = not chains
            if not single:
                rhs = f"({rhs})"
            op = t.text[:-1]
            items[i] = mk(f"= ({lhs} {op} {rhs})")
            for j in range(i + 1, sig[e - 1] + 1):
                items[j] = mk("")
            n += 1

    _walk(tree, fn)
    return tree_text(tree), n


def d_conds(src: str) -> tuple[str, int]:
    tree = build_tree(lex(src))
    n = 0

    def fn(items, owner):
        nonlocal n
        sig = sig_items(items)
        for p, i in enumerate(sig):
            kw = items[i]
            if not (is_tok(kw) and kw.text in ("if", "while", "switch")):
                continue
            if p + 1 < len(sig) and is_tok(items[sig[p + 1]], "let"):
                continue
            q = p + 1
            while q < len(sig) and not is_group(items[sig[q]], "{"):
                q += 1
            if q >= len(sig) or q == p + 1:
                continue
            if q == p + 2 and is_group(items[sig[p + 1]], "("):
                continue
            first, last = sig[p + 1], sig[q - 1]
            items[first] = Group(mk("("), [items[first]] if first == last
                                 else items[first:last + 1], mk(")"))
            for j in range(first + 1, last + 1):
                items[j] = mk("")
            n += 1

    _walk(tree, fn)
    return tree_text(tree), n


def d_chains(src: str) -> tuple[str, int]:
    tree = build_tree(lex(src))
    n = 0

    def fn(items, owner):
        nonlocal n
        sig, chains = find_chains(items)
        pre: dict[int, str] = {}
        post: dict[int, str] = {}
        for ch in chains:
            if len(ch.ops) < 2 or len(set(ch.ops)) != 1 or ch.ops[0] not in ASSOC_OPS:
                continue
            first = sig[ch.starts[0]]
            pre[first] = pre.get(first, "") + "(" * (len(ch.ops) - 1)
            for k in range(1, len(ch.ops)):
                last = sig[ch.ends[k] - 1]
                post[last] = post.get(last, "") + ")"
            n += 1
        if not pre:
            return
        for idx in sorted(set(pre) | set(post), reverse=True):
            if idx in post:
                items.insert(idx + 1, mk(post[idx]))
            if idx in pre:
                items.insert(idx, mk(pre[idx]))

    _walk(tree, fn)
    return tree_text(tree), n


# ----- let inference -------------------------------------------------------------------


def let_sites(text: str) -> list[dict]:
    """Every `let` binding in order: its token offsets and whether it is
    unannotated (`let x = e`). `if let` bindings are not counted."""
    toks = lex(text)
    sig = [t for t in toks if t.sig]
    out = []
    for k, t in enumerate(sig):
        if t.text != "let" or t.kind != "ident":
            continue
        if k > 0 and sig[k - 1].text == "if":
            continue
        if k + 2 >= len(sig) or sig[k + 1].kind != "ident":
            continue
        eq = next((x for x in sig[k + 2:] if x.text in ("=", ";")), None)
        if eq is None or eq.text != "=":
            continue
        out.append({"start": t.start, "name": sig[k + 1].text,
                    "name_end": sig[k + 1].start + len(sig[k + 1].text),
                    "bare": sig[k + 2].text == "=", "eq": eq.start,
                    "line": text.count("\n", 0, t.start) + 1})
    return out


def program_sigs(text: str) -> SigTable:
    base = default_sigs()
    st = SigTable()
    st.ret, st.generic, st.has_params = dict(base.ret), dict(base.generic), dict(base.has_params)
    st.params, st.tparams = dict(base.params), dict(base.tparams)
    st.add_source(text)
    return st


def infer_lets(text: str, sigs: SigTable) -> tuple[str, int]:
    """Annotate unannotated lets whose type is visible syntactically."""
    tree = build_tree(lex(text))
    n = 0

    def fn_bodies(items, sig):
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

    def level(items, env):
        nonlocal n
        sig = sig_items(items)
        bodies = fn_bodies(items, sig)
        p = 0
        while p < len(sig):
            node = items[sig[p]]
            if isinstance(node, Group):
                if not (p > 0 and is_tok(items[sig[p - 1]], kind="annot")):
                    level(node.items, dict(bodies[p]) if p in bodies else env)
                p += 1
                continue
            if is_tok(node, "let") and not (p > 0 and is_tok(items[sig[p - 1]], "if")) \
                    and p + 2 < len(sig):
                name = items[sig[p + 1]].text
                if is_tok(items[sig[p + 2]], ":"):
                    q = p + 3
                    while q < len(sig) and not is_tok(items[sig[q]], "="):
                        q += 1
                    env[name] = compact_text([items[sig[j]] for j in range(p + 3, q)])
                    p = q
                    continue
                if is_tok(items[sig[p + 2]], "="):
                    e = p + 3
                    while e < len(sig) and not is_tok(items[sig[e]], ";"):
                        e += 1
                    init = [items[sig[j]] for j in range(p + 3, e)]
                    for g in init:
                        if isinstance(g, Group):
                            level(g.items, env)
                    ty = infer(init, env, sigs, full=True)
                    if ty:
                        items[sig[p + 1]] = mk(f"{name}: {ty}", "ident")
                        env[name] = ty
                        n += 1
                    p = e
                    continue
            p += 1

    level(tree, {})
    return tree_text(tree), n


# ----- the fastc type oracle ---------------------------------------------------------------

MISMATCH = re.compile(r"type mismatch: expected `(.+)`, got `(.+)`$")


def fastc_check(text: str, fastc: Path) -> list[dict] | None:
    """Diagnostics from `fastc check --output-format json`, or None."""
    with tempfile.TemporaryDirectory(prefix="desugar_") as d:
        src = Path(d) / "prog.fc"
        src.write_text(text)
        r = subprocess.run([str(fastc), "check", "prog.fc", "--output-format", "json"],
                           cwd=d, capture_output=True, text=True, timeout=60)
    try:
        return json.loads(r.stdout).get("diagnostics", [])
    except json.JSONDecodeError:
        return None


def char_offset(raw: bytes, byte_off: int) -> int:
    """fastc spans are byte offsets; Python strings index by character."""
    return len(raw[:byte_off].decode("utf-8", errors="ignore"))


def _literal_nodes(nodes: list) -> tuple[int, int] | None:
    """(start, end) offsets within the span text if `nodes` is a bare literal."""
    if len(nodes) == 1 and is_tok(nodes[0]) and nodes[0].kind in ("int", "float"):
        return nodes[0].start, nodes[0].start + len(nodes[0].text)
    if len(nodes) == 2 and is_tok(nodes[0], "-") and is_tok(nodes[1]) \
            and nodes[1].kind in ("int", "float"):
        return nodes[0].start, nodes[1].start + len(nodes[1].text)
    return None


def literal_edits(span_text: str, expected: str) -> list[tuple[int, int]]:
    """Offsets (relative to span_text) of literals that take the expected type."""
    items = build_tree(lex(span_text))
    sig = sig_items(items)
    nodes = [items[i] for i in sig]
    whole = _literal_nodes(nodes)
    if whole:
        return [whole]
    if nodes and is_tok(nodes[-1], ";"):
        body = nodes[:-1]
        if body and is_tok(body[0], "return"):
            lit = _literal_nodes(body[1:])
            return [lit] if lit else []
        eqs = [k for k, x in enumerate(body) if is_tok(x, "=")]
        if eqs:
            lit = _literal_nodes(body[eqs[-1] + 1:])
            return [lit] if lit else []
        return []
    _, chains = find_chains(items)
    if len(chains) == 1 and chains[0].starts[0] == 0 and chains[0].ends[-1] == len(sig):
        ch = chains[0]
        out = []
        for a, b in zip(ch.starts, ch.ends):
            lit = _literal_nodes([items[sig[j]] for j in range(a, b)])
            if lit:
                out.append(lit)
        if len(out) < len(ch.starts):
            return out
    return []


def _set_let_types(text: str, pending: dict[int, str | None]) -> str:
    """Rewrite the annotation of each pending let (by ordinal): a type
    string sets `: T`, None removes the annotation."""
    sites = let_sites(text)
    edits = []
    for k, ty in pending.items():
        s = sites[k]
        # current annotation spans name_end .. eq (exclusive), or nothing
        edits.append((s["name_end"], s["eq"], f": {ty} " if ty else " "))
    for a, b, rep in sorted(edits, reverse=True):
        text = text[:a] + rep + text[b:]
    return text


def oracle(text: str, pending: list[int], fastc: Path, res: Result) -> str:
    """Resolve pending let types and literal types with fastc check."""
    resolved: dict[int, str] = {}
    idle = 0
    other: list[str] = []     # the program's own errors, from the last round
    for rnd in range(MAX_ROUNDS):
        sentinel = SENTINELS[rnd % len(SENTINELS)]
        todo = [k for k in pending if k not in resolved]
        annotated = _set_let_types(text, {**{k: sentinel for k in todo}, **resolved})
        diags = fastc_check(annotated, fastc)
        res.oracle_rounds = rnd + 1
        if diags is None or any(d.get("rule_id") == "E_PARSE" for d in diags):
            break
        raw = annotated.encode("utf-8")
        sites = let_sites(annotated)
        starts = {sites[k]["start"]: k for k in todo}
        lit_edits: list[tuple[int, int, str]] = []
        progress = False
        other = [f"line {d['span']['line']}: {d.get('message', '')}" for d in diags
                 if d.get("severity") == "error" and "span" in d
                 and char_offset(raw, d["span"]["start"]) not in starts
                 and not any(s_ in d.get("message", "") for s_ in SENTINELS)]
        for d in diags:
            m = MISMATCH.match(d.get("message", ""))
            if not m or "span" not in d:
                continue
            exp, got = m.group(1), m.group(2)
            a, b = char_offset(raw, d["span"]["start"]), char_offset(raw, d["span"]["end"])
            if a in starts and exp == sentinel:
                resolved[starts[a]] = got
                progress = True
                continue
            if exp in NUMERIC_TYPES and got in ("i32", "f64") and exp != got:
                for la, lb in literal_edits(annotated[a:b], exp):
                    lit = annotated[a + la:a + lb]
                    if literal_fits(lit, exp):
                        lit_edits.append((a + la, a + lb, f"cast({exp}, {lit})"))
                    else:
                        res.notes.append(f"line {annotated.count(chr(10), 0, a) + 1}: literal "
                                         f"{lit} does not fit in {exp}; not converted")
        seen = set()
        for a, b, rep in sorted(lit_edits, reverse=True):
            if (a, b) in seen:
                continue
            seen.add((a, b))
            annotated = annotated[:a] + rep + annotated[b:]
            res.sugar["C2"] = res.sugar.get("C2", 0) + 1
            progress = True
        # Back to a text whose pending lets carry no sentinel.
        still = [k for k in pending if k not in resolved]
        text = _set_let_types(annotated, {**{k: None for k in still}, **resolved})
        if progress:
            idle = 0
            continue
        # No progress: done if nothing is pending, else try the other
        # sentinel once (a let whose real type equals this sentinel).
        idle += 1
        if not still or idle >= len(SENTINELS):
            break
    for k in pending:
        if k not in resolved:
            s = let_sites(text)[k]
            res.unresolved.append(s["name"])
            res.notes.append(f"line {s['line']}: could not infer the type of `{s['name']}`; "
                             f"write `let {s['name']}: T = ...`")
    if res.unresolved and other:
        # The parse error for the untyped let would hide these.
        res.notes.append("type inference stopped because of these errors:")
        res.notes.extend(other[:10])
    if resolved:
        res.sugar["C1"] = res.sugar.get("C1", 0) + len(resolved)
    return _set_let_types(text, resolved) if resolved else text


# ----- entry point ------------------------------------------------------------------------


def desugar(src: str, fastc: Path | None = FASTC, use_oracle: bool = True) -> Result:
    res = Result(text=src, changed=False)
    text = src
    for name, stage in (("C4", d_void), ("C9", d_compound), ("C5", d_conds), ("C3", d_chains)):
        text, n = stage(text)
        if n:
            res.sugar[name] = n
    text, n = infer_lets(text, program_sigs(text))
    if n:
        res.sugar["C1"] = n
    pending = [k for k, s in enumerate(let_sites(text)) if s["bare"]]
    if use_oracle and fastc is not None and Path(fastc).exists():
        # Run the oracle when a let is still untyped, or to type literals
        # (C2): that only edits code that would fail to type-check anyway.
        text = oracle(text, pending, Path(fastc), res)
    else:
        for k in pending:
            s = let_sites(text)[k]
            res.unresolved.append(s["name"])
            res.notes.append(f"line {s['line']}: could not infer the type of `{s['name']}` "
                             "without the fastc oracle")
    res.text = text
    res.changed = text != src
    return res


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("file", type=Path)
    ap.add_argument("--no-oracle", action="store_true",
                    help="syntactic inference only; do not run fastc check")
    ap.add_argument("--fastc", type=Path, default=FASTC)
    args = ap.parse_args(argv)
    res = desugar(args.file.read_text(), args.fastc, use_oracle=not args.no_oracle)
    sys.stdout.write(res.text)
    for note in res.notes:
        print(f"desugar: {note}", file=sys.stderr)
    print(f"desugar: sugar={res.sugar} oracle_rounds={res.oracle_rounds}", file=sys.stderr)
    return 1 if res.unresolved else 0


if __name__ == "__main__":
    sys.exit(main())
