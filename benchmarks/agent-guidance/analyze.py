#!/usr/bin/env python3
"""Where do an agent's tokens and turns go? (agent-guidance analysis)

Reads the transcripts that `benchmarks/agent-harness/harness.py run` and
`benchmarks/agent-tasks/run.py run` keep under `<out>/runs/<cell>/` and
prints Markdown tables:

- per (agent, language): runs, mean API calls / tool calls / cost, the
  context size of the first model call, skill loads and their size;
- tool calls by kind (docs, skill, explore, edit, check, prove, build,
  test, sanitizer builds, review), with the bytes they return;
- compiler errors by kind (the `fastc::<kind>` code and the first line of
  the message, with names and numbers blanked);
- Claude Code permission denials by shell feature.

It prints no paths, only counts, so its output can be committed. The
transcripts themselves stay local: they contain local paths.

    python3 -I benchmarks/agent-guidance/analyze.py RUNS_DIR [RUNS_DIR ...]
    python3 -I benchmarks/agent-guidance/analyze.py --json RUNS_DIR
"""

from __future__ import annotations

import argparse
import collections
import json
import re
import sys
from pathlib import Path

# A shell command is split on `&&`, `||`, `;`, `|` and newlines, and each
# part is classified by its first word(s). The first matching rule wins.
RULES: list[tuple[str, re.Pattern]] = [
    ("guide", re.compile(r"^fastc\s+guide\b")),
    ("skill", re.compile(r"skills/fastc|SKILL\.md|vera-language")),
    ("docs", re.compile(r"^fastc\s+(doc|explain|context|--help|help|info)\b|^fastc\s+\w+\s+--help|"
                        r"^(cat|head|sed -n|less)\s+.*(AGENTS|README|CHEATSHEET)\.md")),
    ("verify", re.compile(r"^fastc\s+verify\b")),
    ("check", re.compile(r"^fastc\s+(check|fmt|fix)\b")),
    ("prove", re.compile(r"^fastc\s+(prove|obligations)\b")),
    ("build", re.compile(r"^fastc\s+(build|compile)\b|^(cargo\s+build|zig\s+build)")),
    ("test", re.compile(r"^fastc\s+(test|run)\b|^(\./|build/)\S*|^\$\w+/|^\"\$|^cargo\s+test|^zig\s+test|"
                        r"^vera\s+(run|test|verify|check)|^ASAN_OPTIONS")),
    ("sanitizer", re.compile(r"^(cc|gcc|clang)\b.*-fsanitize")),
    ("cc", re.compile(r"^(cc|gcc|clang)\b")),
    ("review", re.compile(r"^fastc\s+(mutate|review|diff|caps|spec)\b")),
    ("edit", re.compile(r"^(sed\s+-i|perl\s+-[0-9]*pi|python3?\s+-|cat\s*>|tee\b|apply_patch|cp\b|mv\b|rm\b)")),
    ("explore", re.compile(r"^(cat|head|tail|sed|ls|grep|rg|find|wc|nl|git|awk|tree|which|file|stat|diff)\b")),
]
KINDS = [k for k, _ in RULES] + ["fastc-other", "other"]

SPLIT = re.compile(r"\s*(?:&&|\|\||;|\||\n)\s*")
ERR_MIETTE = re.compile(r"Error:\s+fastc::(\w+)\s*\n\s*\n?\s*[×x]\s+([^\n]+)")
ERR_PLAIN = re.compile(r"(?m)^\s*error(?:\[(\w+)\])?:\s+([^\n]+)")


def classify_part(part: str) -> str:
    part = part.strip()
    part = re.sub(r"^(cd\s+\S+\s*$)", "", part)
    part = re.sub(r"^(timeout\s+\S+\s+|env\s+(\w+=\S+\s+)+|\w+=\S+\s+)", "", part)
    part = re.sub(r"^/bin/bash -lc\s+['\"]?", "", part)
    if not part:
        return ""
    for kind, rx in RULES:
        if rx.search(part) if kind == "skill" else rx.match(part):
            return kind
    if part.startswith("fastc"):
        return "fastc-other"
    return "other"


def classify_command(cmd: str) -> list[str]:
    if re.search(r"<<-?\s*['\"]?\w+", cmd) and re.search(r"(cat\s*>|python3?\s+-|tee)", cmd):
        kinds = ["edit"]
        cmd = cmd.split("<<", 1)[0]
    else:
        kinds = []
    for p in SPLIT.split(cmd):
        k = classify_part(p)
        if k:
            kinds.append(k)
    return kinds or ["other"]


def primary(kinds: list[str]) -> str:
    """One kind per tool call: the most 'expensive' step it contains."""
    order = ["verify", "test", "sanitizer", "build", "prove", "check", "review", "edit", "guide", "skill",
             "docs", "cc", "fastc-other", "explore", "other"]
    for k in order:
        if k in kinds:
            return k
    return kinds[0]


def shell_features(cmd: str) -> list[str]:
    f = []
    if "<<" in cmd:
        f.append("heredoc")
    if "$(" in cmd or "`" in cmd:
        f.append("substitution")
    if re.search(r"\$\{?\w", cmd):
        f.append("variable")
    if re.search(r"&&|;|\n", cmd):
        f.append("chain")
    if re.search(r"(?<!\|)\|(?!\|)", cmd):
        f.append("pipe")
    if re.search(r"(^|[;&|]\s*)cd\b", cmd):
        f.append("cd")
    if re.search(r"\bfor\b.*\bdo\b|\bwhile\b.*\bdo\b", cmd, re.S):
        f.append("loop")
    return f or ["simple"]


def norm_err(msg: str) -> str:
    if "type mismatch" not in msg and "cannot cast" not in msg:
        msg = re.sub(r"`[^`]*`", "`_`", msg)
    else:
        # Keep the types' shape (`mref(Vec[_])`), not the element type.
        msg = re.sub(r"\[[^\]`]*\]", "[_]", msg)
    msg = re.sub(r"'[^']*'", "'_'", msg)
    msg = re.sub(r"\b\d+\b", "N", msg)
    msg = re.sub(r"PO-[0-9a-f]+", "PO-_", msg)
    return msg.strip()[:90]


def errors_in(text: str) -> list[str]:
    out = []
    for code, msg in ERR_MIETTE.findall(text):
        out.append(f"{code}: {norm_err(msg)}")
    if not out:
        for code, msg in ERR_PLAIN.findall(text):
            if "obligation" in msg or "not proven" in msg:
                out.append("verify: " + norm_err(msg))
            else:
                out.append(f"{code or 'plain'}: {norm_err(msg)}")
    return out


def run_meta(cell: str) -> tuple[str, str, str]:
    """(agent, lang, task) from a cell directory name."""
    parts = cell.split("-")
    agent = parts[0]
    if len(parts) >= 4 and parts[1] in ("fastc", "c", "rust", "zig", "vera"):
        return agent, parts[1], "-".join(parts[2:-1])
    return agent, "fastc", "-".join(parts[1:-1])


def parse_claude(path: Path) -> dict:
    r = {"calls": [], "tools": [], "denied": [], "skill_chars": 0, "skill_loaded": False, "cost": 0.0,
         "out_tokens": 0, "cache_write": 0, "cache_read": 0, "input": 0}
    uses: dict[str, dict] = {}
    seen = set()
    for line in path.read_text(errors="replace").splitlines():
        try:
            d = json.loads(line)
        except ValueError:
            continue
        t = d.get("type")
        if t == "assistant":
            m = d["message"]
            if m.get("id") not in seen:
                seen.add(m.get("id"))
                u = m.get("usage", {})
                r["calls"].append(u.get("input_tokens", 0) + u.get("cache_read_input_tokens", 0)
                                  + u.get("cache_creation_input_tokens", 0))
            for c in m.get("content", []):
                if c.get("type") == "tool_use":
                    name = c["name"]
                    inp = c.get("input", {})
                    if name == "Bash":
                        kinds = classify_command(inp.get("command", ""))
                    elif name == "Skill":
                        kinds = ["skill"]
                    elif name in ("Read", "Glob", "Grep"):
                        fp = json.dumps(inp)
                        kinds = ["skill"] if "skills/" in fp else (
                            ["docs"] if re.search(r"AGENTS\.md|README|CHEATSHEET", fp) else ["explore"])
                    elif name in ("Edit", "Write", "MultiEdit", "NotebookEdit"):
                        kinds = ["edit"]
                    elif name.startswith("mcp__fastc__"):
                        tool = name.split("__")[-1]
                        kinds = [{"prove": "prove", "check": "check", "stdlib": "docs", "explain": "docs",
                                  "context": "docs", "test": "test"}.get(tool, "review")]
                    else:
                        kinds = ["other"]
                    tu = {"id": c["id"], "name": name, "kinds": kinds, "primary": primary(kinds),
                          "cmd": inp.get("command", ""), "result_chars": 0, "call_index": len(r["calls"]),
                          "mcp": name.startswith("mcp__")}
                    uses[c["id"]] = tu
                    r["tools"].append(tu)
        elif t == "user":
            content = d["message"].get("content")
            if isinstance(content, list):
                for c in content:
                    if c.get("type") == "tool_result":
                        cc = c.get("content")
                        s = cc if isinstance(cc, str) else json.dumps(cc)
                        tu = uses.get(c.get("tool_use_id"))
                        if tu:
                            tu["result_chars"] = len(s)
                            tu["text"] = s if isinstance(cc, str) else " ".join(
                                x.get("text", "") for x in cc if isinstance(x, dict))
                            if tu["name"] == "Skill" or (tu["name"] == "Read" and "skills/" in json.dumps(tu)):
                                r["skill_loaded"] = True
                    elif c.get("type") == "text" and c["text"].startswith("Base directory for this skill"):
                        r["skill_chars"] += len(c["text"])
                        r["skill_loaded"] = True
        elif t == "system" and d.get("subtype") == "permission_denied":
            tu = uses.get(d.get("tool_use_id"))
            if tu:
                tu["denied"] = True
                r["denied"].append(tu)
        elif t == "result":
            r["cost"] = d.get("total_cost_usd") or 0.0
            u = d.get("usage", {})
            r["out_tokens"] = u.get("output_tokens", 0)
            r["cache_write"] = u.get("cache_creation_input_tokens", 0)
            r["cache_read"] = u.get("cache_read_input_tokens", 0)
            r["input"] = u.get("input_tokens", 0)
    for tu in r["tools"]:
        if tu["name"] == "Read" and "skill" in tu["kinds"]:
            r["skill_chars"] += tu["result_chars"]
    return r


# Codex prices used by benchmarks/agent-tasks (USD per 1M tokens):
# uncached input, cached input, output.
CODEX_PRICE = (8.0, 0.40, 40.0)
# Claude Code reports a cost per run but not its price list. A least-squares
# fit of the reported cost on the four token counts of the 235 Claude runs
# of the PR #242 benchmarks gives these (USD per 1M tokens): input, cache
# write (1 h), cache read, output. Used only to split a run's reported cost.
CLAUDE_PRICE = (4.0, 8.0, 0.20, 20.0)


def parse_codex(path: Path) -> dict:
    r = {"calls": [], "tools": [], "denied": [], "skill_chars": 0, "skill_loaded": False, "cost": 0.0,
         "out_tokens": 0, "cache_write": 0, "cache_read": 0, "input": 0}
    for line in path.read_text(errors="replace").splitlines():
        try:
            d = json.loads(line)
        except ValueError:
            continue
        it = d.get("item", {})
        if d.get("type") == "item.completed" and it.get("type") == "command_execution":
            cmd = it.get("command", "")
            m = re.match(r"^/bin/(?:ba)?sh -lc (['\"])(.*)\1$", cmd, re.S)
            inner = m.group(2) if m else cmd
            kinds = classify_command(inner)
            out = it.get("aggregated_output", "") or ""
            tu = {"name": "exec", "kinds": kinds, "primary": primary(kinds), "cmd": inner,
                  "result_chars": len(out), "text": out, "mcp": False}
            if "skill" in kinds and "SKILL.md" in inner:
                r["skill_loaded"] = True
                r["skill_chars"] += min(len(out), 60000)
            r["tools"].append(tu)
        elif d.get("type") == "item.completed" and it.get("type") == "file_change":
            r["tools"].append({"name": "patch", "kinds": ["edit"], "primary": "edit", "cmd": "",
                               "result_chars": 0, "text": "", "mcp": False})
        elif d.get("type") == "item.completed" and it.get("type") == "mcp_tool_call":
            r["tools"].append({"name": "mcp", "kinds": ["review"], "primary": "review", "cmd": "",
                               "result_chars": len(json.dumps(it.get("result", ""))), "text": "", "mcp": True})
        elif d.get("type") == "turn.completed":
            u = d.get("usage", {})
            inp, cached, out = u.get("input_tokens", 0), u.get("cached_input_tokens", 0), u.get("output_tokens", 0)
            r["input"] += inp - cached
            r["cache_read"] += cached
            r["out_tokens"] += out
            r["cost"] += ((inp - cached) * CODEX_PRICE[0] + cached * CODEX_PRICE[1] + out * CODEX_PRICE[2]) / 1e6
    return r


def load(dirs: list[Path]) -> list[dict]:
    rows = []
    for base in dirs:
        runs = base / "runs" if (base / "runs").is_dir() else base
        for cell in sorted(p for p in runs.iterdir() if p.is_dir()):
            tr = cell / "transcript.jsonl"
            if not tr.exists():
                continue
            agent, lang, task = run_meta(cell.name)
            r = parse_claude(tr) if agent == "claude" else parse_codex(tr) if agent == "codex" else None
            if r is None:
                continue
            grade = {}
            if (cell / "grade.json").exists():
                try:
                    grade = json.loads((cell / "grade.json").read_text())
                except ValueError:
                    pass
            r.update(agent=agent, lang=lang, task=task, set=base.name, passed=grade.get("pass"))
            rows.append(r)
    return rows


def mean(xs) -> float:
    xs = list(xs)
    return sum(xs) / len(xs) if xs else 0.0


def median(xs) -> float:
    xs = sorted(xs)
    if not xs:
        return 0.0
    n = len(xs)
    return xs[n // 2] if n % 2 else (xs[n // 2 - 1] + xs[n // 2]) / 2


def group(rows):
    g = collections.defaultdict(list)
    for r in rows:
        g[(r["set"], r["agent"], r["lang"])].append(r)
    return dict(sorted(g.items()))


def table_overview(rows) -> str:
    out = ["| set | agent | lang | runs | cost/run | API calls | tool calls | first-call context (tok) | "
           "skill loaded | skill chars | cache write | cache read | output tok |",
           "|---|---|---|---|---|---|---|---|---|---|---|---|---|"]
    for (s, a, l), rs in group(rows).items():
        first = [r["calls"][0] for r in rs if r["calls"]]
        out.append(
            f"| {s} | {a} | {l} | {len(rs)} | ${mean(r['cost'] for r in rs):.3f} | "
            f"{mean(len(r['calls']) for r in rs) if a == 'claude' else float('nan'):.1f} | "
            f"{mean(len(r['tools']) for r in rs):.1f} | "
            f"{(f'{median(first):,.0f}' if first else '-')} | "
            f"{sum(r['skill_loaded'] for r in rs)}/{len(rs)} | {mean(r['skill_chars'] for r in rs):,.0f} | "
            f"{mean(r['cache_write'] for r in rs):,.0f} | {mean(r['cache_read'] for r in rs):,.0f} | "
            f"{mean(r['out_tokens'] for r in rs):,.0f} |")
    return "\n".join(out)


def wilson(k: int, n: int, z: float = 1.959964) -> tuple[float, float]:
    """Wilson score 95% interval for k successes in n trials."""
    if n == 0:
        return (0.0, 1.0)
    p = k / n
    d = 1 + z * z / n
    c = (p + z * z / (2 * n)) / d
    h = z * ((p * (1 - p) / n + z * z / (4 * n * n)) ** 0.5) / d
    return (max(0.0, c - h), min(1.0, c + h))


def table_outcomes(rows) -> str:
    """Pass rate (Wilson 95%), cost and tokens per passing run, turns."""
    out = ["| set | agent | lang | pass (95% CI) | cost / pass | tokens (in + out) / pass | "
           "API calls / run | tool calls / run | skill loaded |", "|---|---|---|---|---|---|---|---|---|"]
    for (s, a, l), rs in group(rows).items():
        n = len(rs)
        k = sum(1 for r in rs if r["passed"])
        lo, hi = wilson(k, n)
        cost = sum(r["cost"] for r in rs)
        toks = sum(r["input"] + r["cache_write"] + r["cache_read"] + r["out_tokens"] for r in rs)
        calls = f"{mean(len(r['calls']) for r in rs):.1f}" if a == "claude" else "-"
        out.append(f"| {s} | {a} | {l} | {k}/{n} ({100 * lo:.0f}-{100 * hi:.0f}%) | "
                   f"${cost / max(k, 1):.3f} | {toks / max(k, 1):,.0f} | {calls} | "
                   f"{mean(len(r['tools']) for r in rs):.1f} | {sum(r['skill_loaded'] for r in rs)}/{n} |")
    return "\n".join(out)


def table_cost(rows) -> str:
    """Where the money goes: mean tokens per run by kind, and their share
    of the cost at the prices above."""
    out = ["| set | agent | lang | uncached in | cache write | cache read | output | "
           "cost: input / write / read / output |", "|---|---|---|---|---|---|---|---|"]
    for (s, a, l), rs in group(rows).items():
        inp = mean(r["input"] for r in rs)
        cw = mean(r["cache_write"] for r in rs)
        cr = mean(r["cache_read"] for r in rs)
        o = mean(r["out_tokens"] for r in rs)
        if a == "claude":
            p_in, p_w, p_r, p_o = CLAUDE_PRICE
        else:
            p_in, p_r, p_o = CODEX_PRICE
            p_w = 0.0
        parts = [inp * p_in, cw * p_w, cr * p_r, o * p_o]
        tot = sum(parts) or 1.0
        shares = " / ".join(f"{100 * x / tot:.0f}%" for x in parts)
        out.append(f"| {s} | {a} | {l} | {inp:,.0f} | {cw:,.0f} | {cr:,.0f} | {o:,.0f} | "
                   f"${tot / 1e6:.3f}: {shares} |")
    return "\n".join(out)


def table_kinds(rows) -> str:
    kinds = [k for k in KINDS if any(t["primary"] == k for r in rows for t in r["tools"])]
    out = ["| set | agent | lang | " + " | ".join(kinds) + " |", "|---|---|---|" + "---|" * len(kinds)]
    for (s, a, l), rs in group(rows).items():
        cells = []
        for k in kinds:
            n = mean(sum(t["primary"] == k for t in r["tools"]) for r in rs)
            b = mean(sum(t["result_chars"] for t in r["tools"] if t["primary"] == k) for r in rs)
            cells.append(f"{n:.1f} ({b / 1000:.1f}k)" if n else "-")
        out.append(f"| {s} | {a} | {l} | " + " | ".join(cells) + " |")
    return "\n".join(out)


def table_errors(rows, top: int = 25) -> str:
    c = collections.Counter()
    runs_with = collections.defaultdict(set)
    for i, r in enumerate(rows):
        if r["lang"] != "fastc":
            continue
        for t in r["tools"]:
            for e in errors_in(t.get("text", "")):
                c[e] += 1
                runs_with[e].add(i)
    n = sum(1 for r in rows if r["lang"] == "fastc")
    out = [f"| error (kind: first line) | occurrences | runs (of {n}) |", "|---|---|---|"]
    for e, k in c.most_common(top):
        out.append(f"| `{e.replace('|', '/')}` | {k} | {len(runs_with[e])} |")
    return "\n".join(out)


def table_repairs(rows) -> str:
    """Tool calls whose output carried a compiler error, per run."""
    out = ["| set | agent | lang | calls with a compiler error / run | runs with >= 1 |", "|---|---|---|---|---|"]
    for (s, a, l), rs in group(rows).items():
        if l != "fastc":
            continue
        per = [sum(1 for t in r["tools"] if errors_in(t.get("text", ""))) for r in rs]
        out.append(f"| {s} | {a} | {l} | {mean(per):.2f} | {sum(1 for p in per if p)}/{len(rs)} |")
    return "\n".join(out)


def table_denials(rows) -> str:
    c = collections.Counter()
    runs = collections.Counter()
    tot = collections.Counter()
    feats_total = collections.Counter()
    for r in rows:
        if r["agent"] != "claude":
            continue
        key = (r["set"], r["lang"])
        tot[key] += 1
        if r["denied"]:
            runs[key] += 1
        for t in r["denied"]:
            c[key] += 1
            for f in shell_features(t["cmd"]):
                feats_total[(key, f)] += 1
    out = ["| set | lang | runs with a denial | denials / run | denied commands containing ... |",
           "|---|---|---|---|---|"]
    for key in sorted(tot):
        feats = ", ".join(f"{f}: {n}" for (k, f), n in feats_total.most_common() if k == key)
        out.append(f"| {key[0]} | {key[1]} | {runs[key]}/{tot[key]} | {c[key] / tot[key]:.2f} | {feats or '-'} |")
    return "\n".join(out)


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("dirs", nargs="+", type=Path)
    ap.add_argument("--json", action="store_true", help="per-run summary as JSON lines")
    args = ap.parse_args(argv)
    rows = load(args.dirs)
    if args.json:
        for r in rows:
            print(json.dumps({k: r[k] for k in ("set", "agent", "lang", "task", "cost", "skill_loaded",
                                                 "skill_chars", "passed")}
                             | {"api_calls": len(r["calls"]), "tool_calls": len(r["tools"]),
                                "kinds": collections.Counter(t["primary"] for t in r["tools"]),
                                "denied": len(r["denied"])}))
        return 0
    print("## Outcomes\n")
    print(table_outcomes(rows))
    print("\n## Overview (means per run)\n")
    print(table_overview(rows))
    print("\n## Cost split (means per run)\n")
    print(table_cost(rows))
    print("\n## Tool calls by kind (mean per run; bytes returned in parentheses)\n")
    print(table_kinds(rows))
    print("\n## Repair loops (fastC)\n")
    print(table_repairs(rows))
    print("\n## Compiler errors seen (fastC)\n")
    print(table_errors(rows))
    print("\n## Claude Code permission denials\n")
    print(table_denials(rows))
    return 0


if __name__ == "__main__":
    sys.exit(main())
