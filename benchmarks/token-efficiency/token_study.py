#!/usr/bin/env python3
"""Static token study for RFC 0010 (token-efficient bodies).

Takes every examples/**/*.fc file plus the prelude, strips comments
(they are not syntax), and counts tokens before and after each compact
candidate in compact.py. Writes results/static-study.{md,json}.

Tokenizers, best first:
- `o200k_base` and `cl100k_base` via tiktoken (OpenAI BPEs; the closest
  public stand-ins for frontier-model tokenizers, not Claude's own);
- always: characters, and fastC lexical tokens (what the parser sees).
If tiktoken is missing the report says so and the BPE columns are absent.

    python3 -m venv /tmp/tokvenv && /tmp/tokvenv/bin/pip install tiktoken
    /tmp/tokvenv/bin/python token_study.py
    python3 token_study.py            # without tiktoken: proxies only
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import time
from collections import Counter
from pathlib import Path

BASE = Path(__file__).resolve().parent
sys.path.insert(0, str(BASE))
import compact  # noqa: E402
from corpus import REPO, corpus  # noqa: E402
from fclex import Group, build_tree, is_group, is_tok, lex, sig_items, strip_comments  # noqa: E402

RESULTS = BASE / "results"


# ----- tokenizers ------------------------------------------------------------------


def load_tokenizers() -> dict:
    """name -> callable(text) -> count. BPEs only if tiktoken imports."""
    toks = {}
    try:
        import tiktoken
        for enc in ("o200k_base", "cl100k_base"):
            e = tiktoken.get_encoding(enc)
            toks[enc] = (lambda e: lambda s: len(e.encode(s, disallowed_special=())))(e)
    except Exception:  # noqa: BLE001 - missing package or offline
        pass
    toks["chars"] = len
    toks["lexical"] = lambda s: sum(1 for t in lex(s) if t.sig)
    return toks


# ----- corpus structure ------------------------------------------------------------


def split_layers(src: str) -> tuple[str, str]:
    """(body text, everything else): function bodies vs signatures,
    contracts, type declarations and imports."""
    items = build_tree(lex(src))
    bodies: list[str] = []

    def walk(items):
        sig = sig_items(items)
        for p, i in enumerate(sig):
            it = items[i]
            if not isinstance(it, Group):
                continue
            if it.open.text == "{" and _is_fn_body(items, sig, p):
                bodies.append(it.text)
            else:
                walk(it.items)

    walk(items)
    body = "\n".join(bodies)
    rest = src
    for b in bodies:
        rest = rest.replace(b, "{}", 1)
    return body, rest


def _is_fn_body(items, sig, p) -> bool:
    for q in range(p - 1, -1, -1):
        node = items[sig[q]]
        if is_tok(node, ";") or is_group(node, "{"):
            return False
        if is_tok(node, "fn"):
            return True
        if is_tok(node) and node.text == "|":   # closure: part of a body
            return False
    return False


def count_fns(src: str) -> int:
    items = build_tree(lex(src))
    n = 0

    def walk(items):
        nonlocal n
        sig = sig_items(items)
        for p, i in enumerate(sig):
            it = items[i]
            if isinstance(it, Group):
                if it.open.text == "{" and _is_fn_body(items, sig, p):
                    n += 1
                walk(it.items)

    walk(items)
    return n


# ----- the study -------------------------------------------------------------------


def run_study() -> dict:
    toks = load_tokenizers()
    files = [(name, strip_comments(src), src) for name, src in corpus()]
    code = {name: c for name, c, _ in files}

    def total(texts) -> dict[str, int]:
        return {k: sum(f(t) for t in texts) for k, f in toks.items()}

    base = total(code.values())
    raw = total([src for _, _, src in files])
    ex_names = [name for name, _, _ in files if name != "<prelude>"]
    bodies, rest = zip(*(split_layers(c) for c in code.values()))
    body_tot, rest_tot = total(bodies), total(rest)
    nfns = sum(count_fns(c) for c in code.values())

    base_ex = total([code[n] for n in ex_names])
    rows = []
    for cid, (title, fn, compat) in compact.CANDIDATES.items():
        sites = 0
        out = {}
        for name, c in code.items():
            new, n = fn(c)
            sites += n
            out[name] = new
        after = total(list(out.values()))
        after_ex = total([out[n] for n in ex_names])
        rows.append({"id": cid, "title": title, "compat": compat, "sites": sites,
                     "after": after,
                     "saved": {k: base[k] - after[k] for k in base},
                     "saved_examples": {k: base_ex[k] - after_ex[k] for k in base}})

    bundles = {}
    for name, ids in compact.DIALECTS.items():
        out = {}
        sites: Counter = Counter()
        for fname, c in code.items():
            new, s = compact.apply(c, ids)
            sites.update(s)
            out[fname] = new
        after = total(list(out.values()))
        after_ex = total([out[n] for n in ex_names])
        bundles[name] = {"ids": ids, "sites": dict(sites), "after": after,
                         "saved": {k: base[k] - after[k] for k in base},
                         "saved_examples": {k: base_ex[k] - after_ex[k] for k in base}}

    return {
        "generated": time.strftime("%Y-%m-%d"),
        "tokenizers": list(toks),
        "bpe_available": "o200k_base" in toks,
        "files": len(files),
        "functions": nfns,
        "lines_code": sum(c.count("\n") for c in code.values()),
        "baseline_raw": raw,
        "baseline_code": base,
        "baseline_examples": base_ex,
        "body": body_tot,
        "non_body": rest_tot,
        "candidates": rows,
        "bundles": bundles,
        "hotspots": hotspots(code.values(), toks),
        "references": reference_cost(toks),
    }


def hotspots(texts, toks) -> dict:
    """Frequent constructs in function bodies, by lexical-token count."""
    lexcount: Counter = Counter()
    patterns = {
        "cast(T, literal)": r"\bcast\(\s*[a-z0-9]+\s*,\s*-?[0-9][0-9_.xXa-fA-F]*\s*\)",
        "cast(T, expr) (non-literal)": None,
        "cast(...) (all)": r"\bcast\(",
        "let x: T = (annotation)": r"\blet\s+\w+\s*:",
        "addr(...)": r"\baddr\(",
        "addrm(...)": r"\baddrm\(",
        "deref(...)": r"\bderef\(",
        "at(...)": r"\bat\(",
        "x = (x op y)": r"\b(\w+)\s*=\s*\(\s*\1\s*[-+*/%&|^]\s*",
        "-> void": r"->\s*void\b",
        "if/while ( ... ) {": r"\b(?:if|while)\s*\(",
        "while loops": r"\bwhile\s*\(",
        "for loops": r"\bfor\s*\(",
        "vec::/str::/hashmap:: qualified call": r"\b(?:vec|str|hashmap)::\w+\(",
        "discard(...)": r"\bdiscard\(",
    }
    counts = {}
    for t in texts:
        body, _ = split_layers(t)
        for tok in lex(body):
            if tok.sig:
                lexcount[tok.text] += 1
        for name, pat in patterns.items():
            if pat:
                counts[name] = counts.get(name, 0) + len(re.findall(pat, t))
    counts["cast(T, expr) (non-literal)"] = counts.pop("cast(...) (all)") - counts["cast(T, literal)"]
    total_lex = sum(lexcount.values())
    top = [{"token": k, "count": v, "share": round(v / total_lex, 4)}
           for k, v in lexcount.most_common(25)]
    return {"constructs": counts, "top_lexical": top, "body_lexical_total": total_lex}


def reference_cost(toks) -> dict:
    """Prompt-side cost: the reference text each eval variant sends."""
    sys.path.insert(0, str(BASE))
    from eval_compact import reference_text
    out = {}
    for variant in ("current", "compact"):
        text = reference_text(variant)
        out[variant] = {k: f(text) for k, f in toks.items()}
    return out


# ----- report ------------------------------------------------------------------------


def pct(a: int, b: int) -> str:
    return f"{100 * a / b:.1f}%" if b else "n/a"


def render(study: dict) -> str:
    primary = "o200k_base" if study["bpe_available"] else "chars"
    secondary = "cl100k_base" if study["bpe_available"] else "lexical"
    base, body, bex = study["baseline_code"], study["body"], study["baseline_examples"]
    lines = [
        "# Static token study: compact fastC bodies",
        "",
        f"Generated {study['generated']} by `token_study.py`. Corpus: the prelude plus "
        f"{study['files'] - 1} files under `examples/` ({study['functions']} function bodies, "
        f"{study['lines_code']} lines after removing comments).",
        "",
    ]
    if study["bpe_available"]:
        lines.append("Tokenizers: `o200k_base` and `cl100k_base` (tiktoken). These are OpenAI "
                     "BPEs, used as public stand-ins; Claude, Gemini and open-weight models "
                     "tokenize differently, so read the percentages, not the absolute counts.")
    else:
        lines.append("**tiktoken was not available: the columns are proxies** (characters and "
                     "fastC lexical tokens), not BPE token counts.")
    lines += [
        "",
        "| Corpus | " + " | ".join(study["tokenizers"]) + " |",
        "|---|" + "---|" * len(study["tokenizers"]),
        "| Source with comments | " + " | ".join(f"{study['baseline_raw'][k]:,}" for k in study["tokenizers"]) + " |",
        "| Code (comments removed): the baseline | " + " | ".join(f"{base[k]:,}" for k in study["tokenizers"]) + " |",
        "| of which function bodies | " + " | ".join(f"{body[k]:,} ({pct(body[k], base[k])})" for k in study["tokenizers"]) + " |",
        "| of which the prelude | " + " | ".join(f"{base[k] - bex[k]:,} ({pct(base[k] - bex[k], base[k])})" for k in study["tokenizers"]) + " |",
        "",
        f"Savings are against the comment-free baseline. \"% of bodies\" divides by the "
        f"body tokens, since only bodies change (C4 and C8 also touch signatures).",
        "",
        f"| ID | Candidate | Sites | Saved {primary} | % of code | % of bodies | % of code, examples only | Saved {secondary} | % of code | Compatibility |",
        "|---|---|---:|---:|---:|---:|---:|---:|---:|---|",
    ]
    for r in sorted(study["candidates"], key=lambda r: -r["saved"][primary]):
        s1, s2 = r["saved"][primary], r["saved"][secondary]
        se = r["saved_examples"][primary]
        lines.append(f"| {r['id']} | {r['title']} | {r['sites']:,} | {s1:,} | {pct(s1, base[primary])} | "
                     f"{pct(s1, body[primary])} | {pct(se, bex[primary])} | {s2:,} | "
                     f"{pct(s2, base[secondary])} | {r['compat']} |")
    lines += ["", "Bundles (applied in sequence, so overlaps are counted once):", "",
              f"| Bundle | Candidates | Saved {primary} | % of code | % of bodies | % of code, examples only | Saved {secondary} | % of code | Tokens per function ({primary}), before -> after |",
              "|---|---|---:|---:|---:|---:|---:|---:|---|"]
    nf = study["functions"]
    for name, b in study["bundles"].items():
        s1, s2 = b["saved"][primary], b["saved"][secondary]
        se = b["saved_examples"][primary]
        lines.append(f"| {name} | {', '.join(b['ids'])} | {s1:,} | {pct(s1, base[primary])} | "
                     f"{pct(s1, body[primary])} | {pct(se, bex[primary])} | {s2:,} | {pct(s2, base[secondary])} | "
                     f"{base[primary] / nf:.0f} -> {b['after'][primary] / nf:.0f} |")
    ref = study["references"]
    lines += ["", "Prompt side: the reference text each eval variant sends with every request.", "",
              "| Reference | " + " | ".join(study["tokenizers"]) + " |",
              "|---|" + "---|" * len(study["tokenizers"])]
    for v in ("current", "compact"):
        lines.append(f"| {v} | " + " | ".join(f"{ref[v][k]:,}" for k in study["tokenizers"]) + " |")
    hs = study["hotspots"]
    lines += ["", "Hotspots: occurrences in the comment-free corpus.", "",
              "| Construct | Occurrences |", "|---|---:|"]
    for k, v in sorted(hs["constructs"].items(), key=lambda kv: -kv[1]):
        lines.append(f"| `{k}` | {v:,} |")
    lines += ["", f"Most frequent lexical tokens in bodies ({hs['body_lexical_total']:,} in all):", "",
              "| Token | Count | Share |", "|---|---:|---:|"]
    for t in hs["top_lexical"][:15]:
        lines.append(f"| `{t['token']}` | {t['count']:,} | {100 * t['share']:.1f}% |")
    lines += ["", "Caveats:", "",
              "- Static estimate: model-written code may use these constructs at different rates "
              "than the examples and the prelude.",
              "- The compact text is not compiled. The `eval` bundle is checked another way: "
              "compact -> `desugar.py` -> `fastc compile` emits the same C as the original for "
              "every example that compiles today (test_token_efficiency.py).",
              "- C2 only drops a cast where the context fixes the type (other operand, annotated "
              "`let`, assignment, `return`, argument of a non-generic function, `at` index).",
              "- The prelude is a large share of the corpus and is written in one uniform style; "
              "the \"examples only\" column shows the savings without it.",
              ""]
    return "\n".join(lines)


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", type=Path, default=RESULTS)
    ap.add_argument("--print", action="store_true", help="print the markdown table")
    args = ap.parse_args(argv)
    study = run_study()
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / "static-study.json").write_text(json.dumps(study, indent=2) + "\n")
    md = render(study)
    (args.out / "static-study.md").write_text(md)
    if args.print:
        print(md)
    else:
        print(f"wrote {args.out / 'static-study.md'}")
    if not study["bpe_available"]:
        print("note: tiktoken not importable; BPE columns omitted (proxies only)", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
